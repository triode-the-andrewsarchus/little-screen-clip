//! Arrange small compound graphs one scope at a time. Each flattened scope
//! uses the same native Dagre engine, while cross-scope links retain the
//! original endpoints and are routed after every container has its position.
use super::preview_routes::CrossRoutes;
use d2_rs_core::{
    Direction, Edge, EdgeId, Graph, LabelPosition, LayoutOptions, LayoutResult, NodeId, Point,
    Rect, Size,
};
use d2_rs_layout::{EngineKind, LayoutDispatcher};
use std::collections::BTreeMap;

const CONTAINER_GUTTER: f64 = 40.0;

pub(crate) fn apply(graph: &Graph, options: &LayoutOptions, base: &mut LayoutResult) {
    let mixed = graph
        .nodes()
        .any(|(_, node)| node.direction.is_some_and(|dir| dir != graph.direction));
    if !mixed {
        return;
    }
    if let Some(resolved) = layout_compound(graph, options, base) {
        *base = resolved;
    } else {
        base.report
            .warnings
            .push("Some nested directions use the diagram's root axis in this preview.".into());
    }
}

fn layout_compound(
    graph: &Graph,
    options: &LayoutOptions,
    base: &LayoutResult,
) -> Option<LayoutResult> {
    if !supports_scopes(graph) {
        return None;
    }
    let mut children: BTreeMap<Option<NodeId>, Vec<NodeId>> = BTreeMap::new();
    for (id, node) in graph.nodes() {
        children.entry(node.parent).or_default().push(id);
    }
    let packing = Packing {
        graph,
        options,
        children,
    };
    let local = packing.scope(None, graph.direction)?;
    let mut result = base.clone();
    let routes = CrossRoutes::new(graph, &local.boxes);
    let mut direct = local.routes;
    for (id, edge) in graph.edges() {
        let (points, curve) = if let Some(route) = direct.remove(&id) {
            route
        } else {
            let route = routes.route(id, edge.source, edge.target)?;
            if let Some(label) = result.edge_labels.get_mut(&id)
                && !graph.edge_label_percentage_present(id)
            {
                label.position = LabelPosition::UnlockedMiddle;
                label.percentage = longest_leg_center(&route);
                result.edge_label_percentage_commits.insert(id);
            }
            (route, false)
        };
        result.routes.insert(id, points);
        result.route_curves.insert(id, curve);
    }
    result.boxes = local.boxes;
    Some(result)
}

fn supports_scopes(graph: &Graph) -> bool {
    let simple_root = !graph.root_sequence_diagram
        && graph.root_grid_rows.is_none()
        && graph.root_grid_columns.is_none();
    let simple_children = graph.nodes().all(|(id, node)| {
        !graph.is_sequence_diagram(id)
            && node.grid_rows.is_none()
            && node.grid_columns.is_none()
            && node.canvas_position.is_none()
            && node.locked_position.is_none()
            && node.near.is_none()
    });
    simple_root
        && simple_children
        && graph.nodes.len() <= 80
        && graph.edges.len() <= 96
        && graph
            .edge_table_columns
            .iter()
            .all(|columns| columns.source.is_none() && columns.target.is_none())
}

fn longest_leg_center(route: &[Point]) -> f64 {
    let mut walked = 0.0;
    let mut longest = 0.0;
    let mut center = 0.0;
    for leg in route.windows(2) {
        let length = (leg[0].x - leg[1].x).hypot(leg[0].y - leg[1].y);
        if length > longest {
            longest = length;
            center = walked + length / 2.0;
        }
        walked += length;
    }
    if walked > 0.0 { center / walked } else { 0.5 }
}

struct Packing<'a> {
    graph: &'a Graph,
    options: &'a LayoutOptions,
    children: BTreeMap<Option<NodeId>, Vec<NodeId>>,
}

#[derive(Default)]
struct Placement {
    boxes: BTreeMap<NodeId, Rect>,
    routes: BTreeMap<EdgeId, (Vec<Point>, bool)>,
    size: Size,
}

impl Placement {
    fn append(&mut self, mut nested: Self, offset: Point) {
        for rect in nested.boxes.values_mut() {
            translate(&mut rect.origin, offset);
        }
        for (route, _) in nested.routes.values_mut() {
            for point in route {
                translate(point, offset);
            }
        }
        self.boxes.extend(nested.boxes);
        self.routes.extend(nested.routes);
    }
}

impl Packing<'_> {
    fn scope(&self, scope: Option<NodeId>, direction: Direction) -> Option<Placement> {
        let Some(children) = self.children.get(&scope) else {
            return Some(Placement::default());
        };
        let mut projected = Graph::with_direction(direction);
        let mut placements = Vec::new();
        let mut projected_ids = BTreeMap::new();
        for &id in children {
            let mut node = self.graph.node(id)?.clone();
            let nested = self.scope(Some(id), node.direction.unwrap_or(direction))?;
            node.parent = None;
            node.direction = None;
            node.size.width = node.size.width.max(nested.size.width);
            node.size.height = node.size.height.max(nested.size.height);
            let local = projected.add_node(node);
            projected_ids.insert(id, local);
            placements.push((id, local, nested));
        }
        let direct = self.scope_edges(scope, &projected_ids, &mut projected);
        let solved = LayoutDispatcher
            .layout(&projected, EngineKind::Dagre, self.options)
            .ok()?;
        let bounds = placement_bounds(solved.boxes.values().copied())?;
        let gutter = if scope.is_some() {
            CONTAINER_GUTTER
        } else {
            0.0
        };
        let origin = Point {
            x: gutter - bounds.origin.x,
            y: gutter - bounds.origin.y,
        };
        let mut placed = Placement {
            size: Size {
                width: bounds.size.width + 2.0 * gutter,
                height: bounds.size.height + 2.0 * gutter,
            },
            ..Default::default()
        };
        for (id, local, nested) in placements {
            let mut rect = *solved.boxes.get(&local)?;
            translate(&mut rect.origin, origin);
            placed.boxes.insert(id, rect);
            placed.append(nested, rect.origin);
        }
        for (original, local) in direct {
            let mut route = solved.routes.get(&local)?.clone();
            for point in &mut route {
                translate(point, origin);
            }
            placed
                .routes
                .insert(original, (route, solved.route_is_curve(&projected, local)));
        }
        Some(placed)
    }

    fn scope_edges(
        &self,
        scope: Option<NodeId>,
        ids: &BTreeMap<NodeId, NodeId>,
        projected: &mut Graph,
    ) -> Vec<(EdgeId, EdgeId)> {
        let mut direct = Vec::new();
        for (id, edge) in self.graph.edges() {
            let (Some(source), Some(target)) = (
                self.branch(edge.source, scope),
                self.branch(edge.target, scope),
            ) else {
                continue;
            };
            let original_endpoints = source == edge.source && target == edge.target;
            if source == target && !original_endpoints {
                continue;
            }
            let local = projected.add_edge(Edge {
                source: ids[&source],
                target: ids[&target],
            });
            projected.set_edge_arrows(local, self.graph.edge_arrows(id));
            projected.set_edge_label(local, self.graph.edge_label(id).cloned());
            if original_endpoints {
                direct.push((id, local));
            }
        }
        direct
    }

    fn branch(&self, mut id: NodeId, scope: Option<NodeId>) -> Option<NodeId> {
        loop {
            let parent = self.graph.node(id)?.parent;
            if parent == scope {
                return Some(id);
            }
            id = parent?;
        }
    }
}

fn placement_bounds(mut cells: impl Iterator<Item = Rect>) -> Option<Rect> {
    let first = cells.next()?;
    let (left, top, right, bottom) = cells.fold(
        (
            first.origin.x,
            first.origin.y,
            first.right(),
            first.bottom(),
        ),
        |(left, top, right, bottom), cell| {
            (
                left.min(cell.origin.x),
                top.min(cell.origin.y),
                right.max(cell.right()),
                bottom.max(cell.bottom()),
            )
        },
    );
    Some(Rect {
        origin: Point { x: left, y: top },
        size: Size {
            width: right - left,
            height: bottom - top,
        },
    })
}

fn translate(point: &mut Point, offset: Point) {
    point.x += offset.x;
    point.y += offset.y;
}
