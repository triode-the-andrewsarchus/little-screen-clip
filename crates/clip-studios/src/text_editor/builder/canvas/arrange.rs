//! Layer a small semantic graph without interpreting any of the source.
//! Source order breaks ties and feedback edges always have an outside lane.
use super::*;

const GUTTER: f32 = 46.;

fn ranks(count: usize, wires: &[Wire]) -> Vec<usize> {
    let mut ranks = vec![0; count];
    let mut pending = vec![0; count];
    let mut outgoing = vec![Vec::new(); count];
    let mut visited = vec![false; count];
    for wire in wires {
        outgoing[wire.from.node].push(wire.to.node);
        pending[wire.to.node] += 1;
    }
    for _ in 0..count {
        // Break a cycle at the least constrained remaining node.
        let Some(node) = (0..count)
            .filter(|&i| !visited[i])
            .min_by_key(|&i| pending[i])
        else {
            break;
        };
        visited[node] = true;
        for &next in &outgoing[node] {
            if !visited[next] {
                ranks[next] = ranks[next].max(ranks[node] + 1);
                pending[next] -= 1;
            }
        }
    }
    ranks
}

fn rows(count: usize, wires: &[Wire]) -> Vec<Vec<usize>> {
    // A pile of isolated items is a grid, not a single overflowing column.
    if wires.is_empty() {
        let n = (count as f32).sqrt().ceil().max(1.) as usize;
        return (0..n).map(|i| (i..count).step_by(n).collect()).collect();
    }
    let ranks = ranks(count, wires);
    let mut rows = vec![vec![]; 1 + ranks.iter().max().copied().unwrap_or(0)];
    for (i, rank) in ranks.into_iter().enumerate() {
        rows[rank].push(i);
    }
    // Barycentric ordering reduces crossings in fan-in and fan-out groups.
    let mut order = vec![0usize; count];
    for row in &mut rows {
        row.sort_by_cached_key(|&i| {
            let (sum, n) = wires
                .iter()
                .filter(|e| e.to.node == i)
                .fold((0, 0), |(sum, n), e| (sum + order[e.from.node], n + 1));
            (sum * 100).checked_div(n).unwrap_or(usize::MAX)
        });
        for (j, &i) in row.iter().enumerate() {
            order[i] = j;
        }
    }
    rows
}

pub(super) fn layout(cards: &[Card], wires: &[Wire], vertical: bool) -> Vec<Rect> {
    let rows = rows(cards.len(), wires);
    let mut boxes = vec![Rect::NOTHING; cards.len()];
    let orient = |v: Vec2| if vertical { vec2(v.y, v.x) } else { v };
    let mut across = 0.;
    let gap = if wires.iter().any(|e| !e.label.is_empty()) && !vertical {
        142.
    } else {
        76.
    };
    for row in rows {
        let width = row
            .iter()
            .map(|&i| orient(cards[i].size()).x)
            .fold(0., f32::max);
        let height = row
            .iter()
            .map(|&i| orient(cards[i].size()).y + GUTTER)
            .sum::<f32>()
            - GUTTER;
        let mut y = -height * 0.5;
        for i in row {
            let size = cards[i].size();
            let h = orient(size).y;
            let center = orient(vec2(across + width * 0.5, y + h * 0.5)).to_pos2();
            boxes[i] = Rect::from_center_size(cards[i].position.unwrap_or(center), size);
            y += h + GUTTER;
        }
        across += width + gap;
    }
    boxes
}

// Reserve a separate landing point at both ends of fan-in and fan-out.
// Order by opposite screen coordinate, then source order for parallel links.
fn terminals(wires: &[Wire], boxes: &[Rect], incoming: bool) -> Vec<Pos2> {
    let mut groups = vec![Vec::new(); boxes.len()];
    for (i, wire) in wires.iter().enumerate() {
        let (near, far) = if incoming {
            (wire.to, wire.from)
        } else {
            (wire.from, wire.to)
        };
        let other = boxes[far.node];
        let y = far.row.map_or(other.center().y, |row| {
            other.top() + HEADER + (row as f32 + 0.5) * ROW
        });
        groups[near.node].push((i, near.row, y));
    }
    let mut points = vec![Pos2::ZERO; wires.len()];
    for (r, mut ends) in boxes.iter().zip(groups) {
        ends.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));
        for entries in ends.chunk_by(|a, b| a.1 == b.1) {
            let (height, y) = match entries[0].1 {
                Some(index) => (ROW - 3., r.top() + HEADER + (index as f32 + 0.5) * ROW),
                None => (r.height() - 16., r.center().y),
            };
            let spacing = 16f32.min(height / entries.len() as f32);
            let mid = (entries.len() as f32 - 1.) * 0.5;
            for (j, &(i, _, _)) in entries.iter().enumerate() {
                points[i] = pos2(
                    if incoming { r.left() } else { r.right() },
                    y + (j as f32 - mid) * spacing,
                );
            }
        }
    }
    points
}

pub(in crate::text_editor::builder) fn clear_segment(a: Pos2, b: Pos2, boxes: &[Rect]) -> bool {
    let bounds = Rect::from_two_pos(a, b).expand(3.);
    !boxes.iter().any(|r| bounds.intersects(r.shrink(4.)))
}

fn simple(a: Pos2, b: Pos2, lane: f32) -> Vec<Pos2> {
    if (a.y - b.y).abs() < 0.1 && lane == 0. {
        return vec![a, b];
    }
    let x = ((a.x + b.x) * 0.5 + lane).clamp(a.x + 10., b.x - 10.);
    vec![a, pos2(x, a.y), pos2(x, b.y), b]
}

fn route(start: Pos2, end: Pos2, boxes: &[Rect], lane: f32, outer: &mut [f32; 2]) -> Vec<Pos2> {
    if end.x > start.x + 24. {
        let points = simple(start, end, lane);
        if points.windows(2).all(|s| clear_segment(s[0], s[1], boxes)) {
            return points;
        }
    }
    // Use a separate return track outside the intervening boxes. End legs
    // remain in the gutters, including on cycles and self references.
    let above = (start.y + end.y) <= (outer[0] + outer[1]);
    let side = usize::from(!above);
    outer[side] += if above { -32. } else { 32. };
    let y = outer[side];
    let left = start.x + 22. + lane;
    let right = end.x - 22. + lane;
    vec![
        start,
        pos2(left, start.y),
        pos2(left, y),
        pos2(right, y),
        pos2(right, end.y),
        end,
    ]
}

pub(super) fn paths(
    cards: &[Card],
    boxes: &[Rect],
    wires: &[Wire],
    vertical: bool,
) -> Vec<Vec<Pos2>> {
    let orient = |v: Pos2| if vertical { pos2(v.y, v.x) } else { v };
    let oriented: Vec<_> = boxes
        .iter()
        .map(|r| Rect::from_two_pos(orient(r.min), orient(r.max)))
        .collect();
    let bounds = oriented.iter().copied().fold(Rect::NOTHING, Rect::union);
    let mut outer = [bounds.top(), bounds.bottom()];
    let starts = terminals(wires, &oriented, false);
    let ends = terminals(wires, &oriented, true);
    starts
        .into_iter()
        .zip(ends)
        .zip(wires)
        .map(|((a, b), wire)| {
            let lane = ((a.y - b.y) * 0.08).clamp(-12., 12.);
            let mut points = route(a, b, &oriented, lane, &mut outer);
            let inset = |port: Port, point: Pos2| {
                let r = oriented[port.node];
                let d = (2. * (r.center().y - point.y).abs() / r.height()).clamp(0., 1.);
                let inset = match cards[port.node].shape {
                    Shape::Diamond => d,
                    Shape::Ellipse => 1. - (1. - d * d).sqrt(),
                    _ => 0.,
                };
                r.width() * 0.5 * inset
            };
            // Compute obstacles using full bounds, then trim to the actual contour.
            points[0].x -= inset(wire.from, a);
            points.last_mut().unwrap().x += inset(wire.to, b);
            points.into_iter().map(orient).collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycles_and_long_hops_route_around_intervening_cards() {
        let cards: Vec<_> = (0..4).map(|i| Card::new(&i.to_string())).collect();
        let wires: Vec<_> = [(0, 1), (0, 2), (1, 3), (2, 3), (3, 0), (0, 3), (1, 1)]
            .into_iter()
            .map(|(i, j)| Wire::new(i, j, ""))
            .collect();
        for vertical in [false, true] {
            let boxes = layout(&cards, &wires, vertical);
            let tracks = paths(&cards, &boxes, &wires, vertical);
            for (i, r) in boxes.iter().enumerate() {
                assert!(r.is_finite());
                assert!(!boxes[..i].iter().any(|b| b.intersects(*r)));
            }
            assert_ne!(tracks[0][0], tracks[1][0]);
            assert_ne!(tracks[2].last(), tracks[3].last());
            for track in tracks {
                assert!(
                    track.windows(2).all(|s| clear_segment(s[0], s[1], &boxes)),
                    "{track:?} {boxes:?}"
                );
            }
        }
    }
}
