//! Preview-only geometry for short circular scopes and crowded table loops.
use super::compatibility::{Hints, Side};
use d2_rs_core::{
    EdgeId, Graph, LabelPosition, LayoutResult, NodeId, Point, Rect, ShapeKind,
    shape_geometry::{box_intersections, trace_shape_border},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

mod detour;

pub(super) fn arrange(graph: &Graph, layout: &mut LayoutResult, hints: &Hints) -> Vec<String> {
    separate_table_loops(graph, layout);
    let mut scopes = Vec::new();
    if hints.cycle {
        scopes.push(None);
    }
    scopes.extend(
        graph
            .target_node_classes
            .iter()
            .filter(|(_, classes)| {
                classes
                    .iter()
                    .any(|name| hints.cycle_classes.contains(name))
            })
            .map(|(&node, _)| Some(node)),
    );
    let mut moved = BTreeSet::new();
    let mut warnings = Vec::new();
    for scope in scopes {
        if let Some(nodes) = circle(graph, layout, scope) {
            moved.extend(nodes);
        } else if warnings.is_empty() {
            warnings.push("Circular placement needs a scope of three to sixteen ordinary leaf nodes. Other scopes keep their native layout.".into());
        }
    }
    let ports = place_ports(graph, layout, hints);
    if ports.len() < hints.ports.len() {
        warnings.push("Some port boxes remain in their automatic layout. Side anchors need space within a container.".into());
    }
    moved.extend(ports);
    if !moved.is_empty() {
        reroute(graph, layout, &moved);
    }
    if !hints.cycle && hints.cycle_classes.is_empty() && hints.ports.is_empty() {
        detour::avoid_covered_content(graph, layout);
    }
    warnings
}

fn place_ports(graph: &Graph, layout: &mut LayoutResult, hints: &Hints) -> Vec<NodeId> {
    let mut groups: BTreeMap<(NodeId, Side), Vec<NodeId>> = BTreeMap::new();
    for (id, node) in graph.nodes() {
        if let (Some(parent), Some(side)) = (node.parent, hints.ports.get(&node.external_id)) {
            groups.entry((parent, *side)).or_default().push(id);
        }
    }
    let mut placed = Vec::new();
    for ((parent, side), ports) in groups {
        let Some(bounds) = layout.boxes.get(&parent).copied() else {
            continue;
        };
        let vertical = matches!(side, Side::Left | Side::Right);
        let span = if vertical {
            bounds.size.height
        } else {
            bounds.size.width
        };
        let gap = span / (ports.len() + 1) as f64;
        let (position, minimum_gap) = match side {
            Side::Left => (LabelPosition::OutsideRightMiddle, 30.0),
            Side::Right => (LabelPosition::OutsideLeftMiddle, 30.0),
            Side::Top => (LabelPosition::OutsideBottomCenter, 70.0),
            Side::Bottom => (LabelPosition::OutsideTopCenter, 70.0),
        };
        if gap < minimum_gap {
            continue;
        }
        for (index, id) in ports.into_iter().enumerate() {
            let Some(rect) = layout.boxes.get_mut(&id) else {
                continue;
            };
            let start = gap * (index + 1) as f64;
            let center = match side {
                Side::Left => Point {
                    x: bounds.origin.x,
                    y: bounds.origin.y + start,
                },
                Side::Right => Point {
                    x: bounds.right(),
                    y: bounds.origin.y + start,
                },
                Side::Top => Point {
                    x: bounds.origin.x + start,
                    y: bounds.origin.y,
                },
                Side::Bottom => Point {
                    x: bounds.origin.x + start,
                    y: bounds.bottom(),
                },
            };
            let size = 12.0;
            rect.origin = Point {
                x: center.x - size / 2.0,
                y: center.y - size / 2.0,
            };
            rect.size.width = size;
            rect.size.height = size;
            if let Some(label) = layout.node_labels.get_mut(&id) {
                label.position = position;
            }
            placed.push(id);
        }
    }
    placed
}

fn circle(graph: &Graph, layout: &mut LayoutResult, scope: Option<NodeId>) -> Option<Vec<NodeId>> {
    let nodes: Vec<_> = graph
        .nodes()
        .filter(|(_, node)| node.parent == scope)
        .map(|(id, _)| id)
        .collect();
    if !(3..=16).contains(&nodes.len())
        || graph
            .nodes()
            .any(|(_, node)| node.parent.is_some_and(|parent| nodes.contains(&parent)))
        || nodes.iter().any(|id| {
            graph.node(*id).is_none_or(|node| {
                node.locked_position.is_some()
                    || node.canvas_position.is_some()
                    || !matches!(
                        node.shape,
                        ShapeKind::Rectangle | ShapeKind::Circle | ShapeKind::Oval
                    )
            })
        })
    {
        return None;
    }
    let (width, height) = nodes
        .iter()
        .filter_map(|id| layout.boxes.get(id))
        .fold((0.0_f64, 0.0_f64), |(w, h), rect| {
            (w.max(rect.size.width), h.max(rect.size.height))
        });
    let label_width = graph
        .edges()
        .filter(|(_, edge)| nodes.contains(&edge.source) && nodes.contains(&edge.target))
        .filter_map(|(id, _)| graph.edge_label(id))
        .map(|label| label.size.width)
        .fold(0.0_f64, f64::max);
    let separation = 2.0 * (TAU / (2 * nodes.len()) as f64).sin();
    let (center, radius_x, radius_y) = if let Some(scope) = scope {
        let bounds = *layout.boxes.get(&scope)?;
        let horizontal = (bounds.size.width - width) / 2.0 - 18.0;
        let vertical = (bounds.size.height - height) / 2.0 - 14.0;
        if horizontal * separation < width * 0.75 || vertical * separation < height * 0.66 {
            return None;
        }
        (bounds.center(), horizontal, vertical)
    } else {
        let radius = (width.max(height) + 38.0 + label_width * 0.6) / separation;
        (Point::default(), radius, radius)
    };
    for (index, node) in nodes.iter().enumerate() {
        let rect = layout.boxes.get_mut(node)?;
        let angle = (index as f64 / nodes.len() as f64 - 0.25) * TAU;
        rect.origin = Point {
            x: center.x + radius_x * angle.cos() - rect.size.width / 2.0,
            y: center.y + radius_y * angle.sin() - rect.size.height / 2.0,
        };
    }
    Some(nodes)
}

fn reroute(graph: &Graph, layout: &mut LayoutResult, moved: &BTreeSet<NodeId>) {
    let mut pairs = BTreeMap::new();
    for (id, edge) in graph
        .edges()
        .filter(|(_, edge)| moved.contains(&edge.source) || moved.contains(&edge.target))
    {
        let Some(source) = layout.boxes.get(&edge.source).copied() else {
            continue;
        };
        let Some(target) = layout.boxes.get(&edge.target).copied() else {
            continue;
        };
        if edge.source == edge.target {
            let label_width = graph.edge_label(id).map_or(0.0, |label| label.size.width);
            top_loop(layout, id, source, 0, label_width);
            continue;
        }
        let count = pairs
            .entry((edge.source.min(edge.target), edge.source.max(edge.target)))
            .or_insert(0usize);
        let from = source.center();
        let to = target.center();
        let length = (to.x - from.x).hypot(to.y - from.y).max(1.0);
        let offset = if *count == 0 {
            0.0
        } else {
            let side = if *count % 2 == 1 { 1.0 } else { -1.0 };
            side * count.div_ceil(2) as f64
                * if edge.source < edge.target {
                    50.0
                } else {
                    -50.0
                }
        };
        *count += 1;
        let midpoint = Point {
            x: (from.x + to.x) / 2.0 + offset * (to.y - from.y) / length,
            y: (from.y + to.y) / 2.0 - offset * (to.x - from.x) / length,
        };
        let endpoint = |node, rect, center| {
            let point = box_intersections(rect, center, midpoint)
                .into_iter()
                .next()
                .unwrap_or(center);
            graph.node(node).map_or(point, |node| {
                trace_shape_border(node.shape, rect, point, midpoint)
            })
        };
        layout.routes.insert(
            id,
            vec![
                endpoint(edge.source, source, from),
                midpoint,
                endpoint(edge.target, target, to),
            ],
        );
        layout.route_curves.insert(id, false);
        if let Some(label) = layout.edge_labels.get_mut(&id) {
            label.position = LabelPosition::InsideMiddleCenter;
        }
    }
}

fn separate_table_loops(graph: &Graph, layout: &mut LayoutResult) {
    let mut by_table: BTreeMap<NodeId, Vec<EdgeId>> = BTreeMap::new();
    for (id, edge) in graph.edges().filter(|(_, edge)| edge.source == edge.target) {
        if graph
            .node(edge.source)
            .is_some_and(|node| node.shape == ShapeKind::SqlTable)
            && graph.edge_label(id).is_some()
            && graph.edge_table_columns(id).source.is_none()
            && graph.edge_table_columns(id).target.is_none()
        {
            by_table.entry(edge.source).or_default().push(id);
        }
    }
    for (node, labels) in by_table {
        if !(2..=3).contains(&labels.len()) {
            continue;
        }
        let Some(rect) = layout.boxes.get(&node).copied() else {
            continue;
        };
        let extends_left = rect.origin.x - 80.0;
        let extends_right = rect.right() + 80.0;
        let above = rect.origin.y - 140.0;
        if layout.boxes.iter().any(|(id, bounds)| {
            *id != node
                && bounds.bottom() > above
                && bounds.origin.y < rect.origin.y
                && bounds.right() > extends_left
                && bounds.origin.x < extends_right
        }) {
            continue;
        }
        for (level, id) in labels.into_iter().enumerate() {
            let width = graph.edge_label(id).map_or(0.0, |label| label.size.width);
            top_loop(layout, id, rect, level, width);
        }
    }
}

fn top_loop(layout: &mut LayoutResult, id: EdgeId, rect: Rect, level: usize, width: f64) {
    let y = rect.origin.y;
    let top = y - 40.0 - 42.0 * level as f64;
    let center = rect.center().x;
    let spread = rect.size.width * (0.22 + 0.1 * level as f64);
    let outer = (width / 2.0 + 10.0).max(spread);
    layout.routes.insert(
        id,
        vec![
            Point {
                x: center - spread,
                y,
            },
            Point {
                x: center - spread,
                y: top + 12.0,
            },
            Point {
                x: center - outer,
                y: top,
            },
            Point {
                x: center + outer,
                y: top,
            },
            Point {
                x: center + spread,
                y: top + 12.0,
            },
            Point {
                x: center + spread,
                y,
            },
        ],
    );
    layout.route_curves.insert(id, false);
    if let Some(label) = layout.edge_labels.get_mut(&id) {
        label.position = LabelPosition::OutsideTopCenter;
    }
}
