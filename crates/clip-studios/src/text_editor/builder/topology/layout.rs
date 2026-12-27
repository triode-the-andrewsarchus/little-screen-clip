//! Resolve the relative position implied by both ports. Each group packs
//! its own children first. At the next level we align actual descendant
//! sockets, rather than centering the whole group on a remote service.
use super::*;
use std::collections::VecDeque;
mod route;

const GAP: Vec2 = Vec2::new(110., 82.);
const HEADER: f32 = 42.;

pub(super) struct Plan {
    pub frames: Vec<Rect>,
    pub groups: Vec<usize>,
    pub routes: Vec<Route>,
    pub bounds: Rect,
}
pub(super) struct Route {
    pub points: Vec<Pos2>,
    pub label: Option<Rect>,
}

impl Plan {
    pub(super) fn build(net: &Network) -> Self {
        let packed = Region::children(net, None);
        let mut frames = vec![Rect::NOTHING; net.nodes.len()];
        let mut groups = Vec::new();
        for (i, r) in packed.boxes.into_iter().rev() {
            frames[i] = r;
            if net.nodes[i].part.kind == Kind::Group {
                groups.push(i);
            }
        }
        let routes = route::draw(net, &frames);
        let mut bounds = packed.bounds;
        for route in &routes {
            bounds = bounds.union(Rect::from_points(&route.points));
            if let Some(label) = route.label {
                bounds = bounds.union(label);
            }
        }
        Self {
            frames,
            groups,
            routes,
            bounds: bounds.expand(22.),
        }
    }
    pub(super) fn socket(&self, pin: Socket) -> Pos2 {
        pin.side.on(self.frames[pin.node])
    }
    pub(super) fn heading(&self, i: usize) -> Rect {
        header(self.frames[i])
    }
    pub(super) fn focus(&self, pick: Pick) -> Rect {
        match pick {
            Pick::Port(p) => self.frames[p.node],
            Pick::Link(i) => Rect::from_points(&self.routes[i].points),
        }
    }
}

fn header(r: Rect) -> Rect {
    Rect::from_min_size(r.min, vec2(r.width(), HEADER))
}

struct Region {
    boxes: Vec<(usize, Rect)>,
    bounds: Rect,
}

#[derive(Clone, Copy)]
struct Attachment {
    block: usize,
    pin: Socket,
}

impl Region {
    fn part(net: &Network, i: usize) -> Self {
        let size = match net.nodes[i].part.kind {
            Kind::Junction => vec2(60., 42.),
            Kind::Service => vec2(132., 110.),
            Kind::Group => {
                let mut region = Self::children(net, Some(i));
                region.bounds = Rect::from_min_max(
                    region.bounds.min - vec2(30., HEADER + 22.),
                    region.bounds.max + vec2(30., 30.),
                );
                region.boxes.push((i, region.bounds));
                return region;
            }
        };
        let bounds = Rect::from_center_size(Pos2::ZERO, size);
        Self {
            boxes: vec![(i, bounds)],
            bounds,
        }
    }

    fn children(net: &Network, owner: Option<usize>) -> Self {
        let mut local = vec![None; net.nodes.len()];
        let mut parts = Vec::new();
        for (i, node) in net.nodes.iter().enumerate() {
            if node.part.parent != owner {
                continue;
            }
            let region = Self::part(net, i);
            for &(j, _) in &region.boxes {
                local[j] = Some(parts.len());
            }
            parts.push(Some(region));
        }
        let mut adj = vec![Vec::new(); parts.len()];
        let direct = |pin: Socket| {
            Some(Attachment {
                block: local[pin.node]?,
                pin,
            })
        };
        let edges = net
            .links
            .iter()
            .map(|l| l.connection.ends)
            .chain(net.align.iter().copied());
        for [a, b] in edges {
            if let (Some(a), Some(b)) = (direct(a), direct(b))
                && a.block != b.block
            {
                adj[a.block].push([a, b]);
                adj[b.block].push([b, a]);
            }
        }
        let mut components = Vec::new();
        for seed in 0..parts.len() {
            let Some(mut cluster) = parts[seed].take() else {
                continue;
            };
            let mut placed = vec![(seed, cluster.bounds)];
            let mut queue = VecDeque::from([seed]);
            while let Some(i) = queue.pop_front() {
                for &[a, b] in &adj[i] {
                    if let Some(other) = parts[b.block].take() {
                        cluster.attach(other, a, b, &mut placed);
                        queue.push_back(b.block);
                    }
                }
            }
            components.push(cluster);
        }
        // Adding an empty group must not displace an existing diagram.
        components.sort_by_key(|r| std::cmp::Reverse(r.boxes.len()));
        Self::pack(components)
    }

    fn center(&self, id: usize) -> Pos2 {
        self.boxes
            .iter()
            .find(|(i, _)| *i == id)
            .expect("local descendant")
            .1
            .center()
    }
    fn attach(
        &mut self,
        other: Self,
        a: Attachment,
        b: Attachment,
        placed: &mut Vec<(usize, Rect)>,
    ) {
        let root = placed
            .iter()
            .find(|(i, _)| *i == a.block)
            .expect("placed sibling")
            .1;
        let delta = self.center(a.pin.node) - other.center(b.pin.node);
        let mut direction = a.pin.side.normal() - b.pin.side.normal();
        if direction == Vec2::ZERO {
            direction = a.pin.side.normal().rot90();
        }
        let stride = root.size() * 0.5 + other.bounds.size() * 0.5 + GAP;
        let mut offset = root.center() - other.bounds.center();
        for axis in 0..2 {
            if direction[axis] == 0. {
                offset[axis] = delta[axis];
            } else {
                offset[axis] += direction[axis].signum() * stride[axis];
            }
        }
        // A fork can ask for the same position twice. Extend the second
        // run in its authored direction until it clears all siblings.
        let step = (other.bounds.size() + GAP) * direction.normalized();
        while placed
            .iter()
            .any(|(_, r)| r.expand(48.).intersects(other.bounds.translate(offset)))
        {
            offset += step;
        }
        placed.push((b.block, other.bounds.translate(offset)));
        self.merge(other, offset);
    }

    fn merge(&mut self, child: Self, offset: Vec2) {
        self.bounds = self.bounds.union(child.bounds.translate(offset));
        self.boxes.extend(
            child
                .boxes
                .into_iter()
                .map(|(i, r)| (i, r.translate(offset))),
        );
    }

    fn pack(components: Vec<Self>) -> Self {
        if components.is_empty() {
            return Self {
                bounds: Rect::from_center_size(Pos2::ZERO, vec2(184., 82.)),
                boxes: Vec::new(),
            };
        }
        let area = components
            .iter()
            .map(|c| (c.bounds.width() + GAP.x) * (c.bounds.height() + GAP.y))
            .sum::<f32>();
        let width = (area * 1.75).sqrt();
        let mut result = Self {
            bounds: Rect::NOTHING,
            boxes: Vec::new(),
        };
        let mut at = Pos2::ZERO;
        for c in components {
            if at.x > 0. && at.x + c.bounds.width() > width {
                at = pos2(0., result.bounds.bottom() + GAP.y);
            }
            let r = c.bounds;
            result.merge(c, at - r.min);
            at.x += r.width() + GAP.x;
        }
        result
    }
}
