//! The two authored directions can be perpendicular, opposite or parallel.
//! Reserve straight leads for the arrowheads, then compare elbows and clear
//! channels, preferring a crossing to running on top of another wire.
use super::*;

pub(super) fn draw(net: &Network, frames: &[Rect]) -> Vec<Route> {
    let mut blocks: Vec<_> = frames
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            if net.nodes[i].part.kind == Kind::Group {
                header(r)
            } else {
                r
            }
        })
        .collect();
    let mut routes = Vec::new();
    let mut occupied = Vec::new();
    for (i, link) in net.links.iter().enumerate() {
        let c = &link.connection;
        let tips = std::array::from_fn(|end| endpoint(net, frames, i, end));
        let points = path(tips, c.ends.map(|p| p.side), &blocks, &occupied);
        let label = caption(&points, &c.title, &blocks, &occupied);
        if let Some(r) = label {
            blocks.push(r.expand(3.));
        }
        occupied.extend(
            points
                .windows(2)
                .map(|pair| Rect::from_two_pos(pair[0], pair[1])),
        );
        routes.push(Route { points, label });
    }
    routes
}

fn endpoint(net: &Network, frames: &[Rect], link: usize, end: usize) -> Pos2 {
    let c = &net.links[link].connection;
    let pin = c.ends[end];
    let mut anchor = pin.side.on(frames[pin.node]);
    if c.boundary[end]
        && let Some(i) = net.nodes[pin.node].part.parent
    {
        if pin.side.normal().x == 0. {
            anchor.y = pin.side.on(frames[i]).y;
        } else {
            anchor.x = pin.side.on(frames[i]).x;
        }
    }
    let shared = net.sockets(pin);
    if shared.len() > 1 {
        let index = shared.iter().position(|&i| i == link).unwrap_or_default()
            + usize::from(end == 1 && c.ends[0] == c.ends[1]);
        let spacing = 14_f32.min(36. / shared.len() as f32);
        anchor +=
            pin.side.normal().rot90() * (index as f32 - 0.5 * (shared.len() - 1) as f32) * spacing;
    }
    anchor
}

fn caption(path: &[Pos2], text: &str, blocks: &[Rect], wires: &[Rect]) -> Option<Rect> {
    let preferred = canvas::link_label(text, path)?;
    let clear = |r: &Rect| {
        let margin = r.expand(17.); // Leave ports and arrowheads visible.
        !blocks.iter().any(|b| b.intersects(margin))
            && !wires.iter().any(|wire| wire.intersects(r.expand(3.)))
    };
    if clear(&preferred) {
        return Some(preferred);
    }
    let mut segments: Vec<_> = path.windows(2).collect();
    segments.sort_by_key(|p| std::cmp::Reverse(p[0].distance(p[1]) as u32));
    for max_width in [preferred.width(), 72., 46.] {
        let size = vec2(preferred.width().min(max_width), preferred.height());
        for p in &segments {
            for t in [0.5, 0.33, 0.67] {
                let candidate = Rect::from_center_size(p[0].lerp(p[1], t), size);
                if clear(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn path(tips: [Pos2; 2], sides: [Side; 2], blocks: &[Rect], occupied: &[Rect]) -> Vec<Pos2> {
    let start = tips[0] + sides[0].normal() * 20.;
    let end = tips[1] + sides[1].normal() * 20.;
    let mut best = Vec::new();
    let mut cost = f32::INFINITY;
    let mut offer = |bends: &[Pos2]| {
        let mut candidate = vec![tips[0], start];
        candidate.extend_from_slice(bends);
        candidate.extend([end, tips[1]]);
        let score = score(&candidate, blocks, occupied);
        if score < cost {
            cost = score;
            best = candidate;
        }
        score
    };
    let shortest = (start.x - end.x).abs() + (start.y - end.y).abs() + 40.;
    let elbow = offer(&[pos2(start.x, end.y)]).min(offer(&[pos2(end.x, start.y)]));
    if elbow > shortest + 36. {
        for lane in channels(start, end, blocks) {
            offer(&[pos2(lane.x, start.y), pos2(lane.x, end.y)]);
            offer(&[pos2(start.x, lane.y), pos2(end.x, lane.y)]);
        }
    }
    simplify(best)
}

fn channels(start: Pos2, end: Pos2, blocks: &[Rect]) -> impl Iterator<Item = Pos2> {
    let mut lanes = vec![start.lerp(end, 0.5)];
    let corridor = Rect::from_two_pos(start, end).expand(42.);
    for r in blocks.iter().filter(|r| r.intersects(corridor)) {
        let range = r.expand(20.);
        lanes.extend([range.min, range.max]);
    }
    let outside = blocks
        .iter()
        .copied()
        .fold(corridor, Rect::union)
        .expand(20.);
    lanes.extend([outside.min, outside.max]);
    lanes.into_iter()
}

fn score(path: &[Pos2], blocks: &[Rect], occupied: &[Rect]) -> f32 {
    let mut cost = 0.;
    let mut previous = Vec2::ZERO;
    for (i, p) in path.windows(2).enumerate() {
        let delta = p[1] - p[0];
        if delta.length_sq() < 0.01 {
            continue;
        }
        if previous.dot(delta) < 0. {
            return f32::MAX;
        }
        if previous != Vec2::ZERO && previous.dot(delta) == 0. {
            cost += 36.;
        }
        previous = delta;
        cost += delta.length();
        if i > 0 && i + 2 < path.len() && !canvas::clear_segment(p[0], p[1], blocks) {
            cost += 100_000.;
        }
        let area = Rect::from_two_pos(p[0], p[1]).expand(6.);
        for other in occupied.iter().filter(|r| r.intersects(area)) {
            cost += if (delta.x == 0.) == (other.width() == 0.) {
                1500.
            } else {
                50.
            };
        }
    }
    cost
}

fn simplify(points: Vec<Pos2>) -> Vec<Pos2> {
    let mut path: Vec<Pos2> = Vec::new();
    for p in points {
        if let Some(&last) = path.last() {
            if p.distance(last) < 0.01 {
                continue;
            }
            if path.len() > 1 && (p - last).dot(last - path[path.len() - 2]) > 0. {
                path.pop();
            }
        }
        path.push(p);
    }
    path
}
