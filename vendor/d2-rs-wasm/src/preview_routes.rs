//! Orthogonal links between independently laid-out scopes.
use d2_rs_core::{EdgeId, Graph, NodeId, Point, Rect, shape_geometry::trace_shape_border};
use std::collections::{BTreeMap, BTreeSet};

const CLEARANCE: f64 = 10.0;

pub(crate) struct CrossRoutes<'a> {
    graph: &'a Graph,
    boxes: &'a BTreeMap<NodeId, Rect>,
    outgoing: BTreeMap<NodeId, Vec<EdgeId>>,
    incoming: BTreeMap<NodeId, Vec<EdgeId>>,
    headings: Vec<Rect>,
}

impl<'a> CrossRoutes<'a> {
    pub(crate) fn new(graph: &'a Graph, boxes: &'a BTreeMap<NodeId, Rect>) -> Self {
        let mut outgoing: BTreeMap<NodeId, Vec<EdgeId>> = BTreeMap::new();
        let mut incoming: BTreeMap<NodeId, Vec<EdgeId>> = BTreeMap::new();
        for (id, edge) in graph.edges() {
            outgoing.entry(edge.source).or_default().push(id);
            incoming.entry(edge.target).or_default().push(id);
        }
        let parents: BTreeSet<_> = graph.nodes().filter_map(|(_, node)| node.parent).collect();
        let headings = parents
            .iter()
            .filter_map(|id| {
                let node = graph.node(*id)?;
                let size = node.label_size?;
                let rect = *boxes.get(id)?;
                let origin = node.external_label.map_or(
                    Point {
                        x: rect.center().x - size.width / 2.0,
                        y: rect.origin.y - size.height - 6.0,
                    },
                    |label| label.at_position(node.label_position).top_left(rect, 6.0),
                );
                Some(expanded(Rect { origin, size }, CLEARANCE * 0.4))
            })
            .collect();
        Self {
            graph,
            boxes,
            outgoing,
            incoming,
            headings,
        }
    }

    pub(crate) fn route(&self, id: EdgeId, from: NodeId, to: NodeId) -> Option<Vec<Point>> {
        let ancestors = self
            .ancestors(from)
            .chain(self.ancestors(to))
            .collect::<BTreeSet<_>>();
        let source = *self.boxes.get(&from)?;
        let target = *self.boxes.get(&to)?;
        let side_obstacles: Vec<_> = self
            .boxes
            .iter()
            .filter(|(id, _)| **id != from && **id != to && !ancestors.contains(id))
            .map(|(_, rect)| expanded(*rect, CLEARANCE * 0.5))
            .chain(self.headings.iter().copied())
            .collect();
        let mut obstacles = side_obstacles.clone();
        obstacles.extend([
            expanded(source, CLEARANCE * 0.5),
            expanded(target, CLEARANCE * 0.5),
        ]);
        let frame = outside_frame(&obstacles);
        let left = fraction(&self.outgoing[&from], id);
        let right = fraction(&self.incoming[&to], id);
        let mut best: Option<(f64, Vec<Point>)> = None;
        for (start, a) in ports(source, left) {
            for (end, b) in ports(target, right) {
                if segment_crosses(start, a, &side_obstacles)
                    || segment_crosses(end, b, &side_obstacles)
                {
                    continue;
                }
                let outside = outside_corridors(start, a, end, b, frame);
                for path in corridors(a, b, &obstacles).chain(outside) {
                    if path
                        .windows(2)
                        .any(|p| segment_crosses(p[0], p[1], &obstacles))
                    {
                        continue;
                    }
                    let start = trace_shape_border(self.graph.node(from)?.shape, source, start, a);
                    let end = trace_shape_border(self.graph.node(to)?.shape, target, end, b);
                    let mut path = [vec![start], path.to_vec(), vec![end]].concat();
                    path.dedup();
                    let length: f64 = path.windows(2).map(|p| distance(p[0], p[1])).sum();
                    let score = length + path.len() as f64 * 8.0;
                    if best.as_ref().is_none_or(|(cost, _)| score < *cost) {
                        best = Some((score, path));
                    }
                }
            }
        }
        best.map(|(_, path)| path)
    }

    fn ancestors(&self, start: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(start), |id| self.graph.node(*id)?.parent).skip(1)
    }
}

fn fraction(edges: &[EdgeId], id: EdgeId) -> f64 {
    let rank = edges.iter().position(|edge| *edge == id).unwrap_or(0);
    (rank + 1) as f64 / (edges.len() + 1) as f64
}

fn ports(rect: Rect, fraction: f64) -> [(Point, Point); 4] {
    let x = rect.origin.x + rect.size.width * fraction;
    let y = rect.origin.y + rect.size.height * fraction;
    let top = rect.origin.y;
    let bottom = rect.bottom();
    let left = rect.origin.x;
    let right = rect.right();
    [
        (
            Point { x, y: top },
            Point {
                x,
                y: top - CLEARANCE,
            },
        ),
        (
            Point { x, y: bottom },
            Point {
                x,
                y: bottom + CLEARANCE,
            },
        ),
        (
            Point { x: left, y },
            Point {
                x: left - CLEARANCE,
                y,
            },
        ),
        (
            Point { x: right, y },
            Point {
                x: right + CLEARANCE,
                y,
            },
        ),
    ]
}

fn expanded(rect: Rect, by: f64) -> Rect {
    Rect {
        origin: Point {
            x: rect.origin.x - by,
            y: rect.origin.y - by,
        },
        size: d2_rs_core::Size {
            width: rect.size.width + 2.0 * by,
            height: rect.size.height + 2.0 * by,
        },
    }
}

fn corridors(a: Point, b: Point, obstacles: &[Rect]) -> impl Iterator<Item = [Point; 6]> {
    let through_x = [a.x, b.x, (a.x + b.x) / 2.0].into_iter().chain(
        obstacles
            .iter()
            .flat_map(|rect| [rect.origin.x, rect.right()]),
    );
    let through_y = [a.y, b.y, (a.y + b.y) / 2.0].into_iter().chain(
        obstacles
            .iter()
            .flat_map(|rect| [rect.origin.y, rect.bottom()]),
    );
    through_x
        .map(move |x| [a, a, Point { x, y: a.y }, Point { x, y: b.y }, b, b])
        .chain(through_y.map(move |y| [a, a, Point { x: a.x, y }, Point { x: b.x, y }, b, b]))
}

fn outside_frame(boxes: &[Rect]) -> Rect {
    let (x, y, right, bottom) = boxes.iter().fold(
        (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ),
        |(x, y, right, bottom), rect| {
            (
                x.min(rect.origin.x),
                y.min(rect.origin.y),
                right.max(rect.right()),
                bottom.max(rect.bottom()),
            )
        },
    );
    expanded(
        Rect {
            origin: Point { x, y },
            size: d2_rs_core::Size {
                width: right - x,
                height: bottom - y,
            },
        },
        22.0,
    )
}

fn outside_corridors(
    start: Point,
    a: Point,
    end: Point,
    b: Point,
    bounds: Rect,
) -> [[Point; 6]; 2] {
    let exit = |point: Point, next: Point| {
        if next.x < point.x {
            Point {
                x: bounds.origin.x,
                y: next.y,
            }
        } else if next.x > point.x {
            Point {
                x: bounds.right(),
                y: next.y,
            }
        } else if next.y < point.y {
            Point {
                x: next.x,
                y: bounds.origin.y,
            }
        } else {
            Point {
                x: next.x,
                y: bounds.bottom(),
            }
        }
    };
    let (u, v) = (exit(start, a), exit(end, b));
    match (start.x != a.x, end.x != b.x) {
        (true, true) => [bounds.origin.y, bounds.bottom()]
            .map(|y| [a, u, Point { x: u.x, y }, Point { x: v.x, y }, v, b]),
        (false, false) => [bounds.origin.x, bounds.right()]
            .map(|x| [a, u, Point { x, y: u.y }, Point { x, y: v.y }, v, b]),
        (horizontal, _) => {
            let corner = if horizontal {
                Point { x: u.x, y: v.y }
            } else {
                Point { x: v.x, y: u.y }
            };
            [[a, u, corner, v, b, b]; 2]
        }
    }
}

fn segment_crosses(a: Point, b: Point, obstacles: &[Rect]) -> bool {
    obstacles.iter().any(|rect| {
        if a.x == b.x {
            rect.origin.x < a.x
                && a.x < rect.right()
                && a.y.min(b.y) < rect.bottom()
                && a.y.max(b.y) > rect.origin.y
        } else {
            rect.origin.y < a.y
                && a.y < rect.bottom()
                && a.x.min(b.x) < rect.right()
                && a.x.max(b.x) > rect.origin.x
        }
    })
}

fn distance(left: Point, right: Point) -> f64 {
    (left.x - right.x).abs() + (left.y - right.y).abs()
}
