//! Layer a small semantic graph without interpreting any of the source.
//! Source order breaks ties and feedback edges always have an outside lane.
use super::*;

const GUTTER: f32 = 46.;

pub(super) fn ranks(count: usize, wires: &[Wire]) -> Vec<usize> {
    let mut ranks = vec![0; count];
    let mut pending = vec![0; count];
    let mut outgoing = vec![Vec::new(); count];
    let mut visited = vec![false; count];
    for wire in wires {
        outgoing[wire.from.node].push(wire.to.node);
        pending[wire.to.node] += 1;
    }
    for _ in 0..count {
        // When only cycles remain, prefer the frontier of an already
        // placed path. A new feedback edge should not move its source above
        // the diagram's initial state.
        let Some(node) = (0..count)
            .filter(|&i| !visited[i])
            .min_by_key(|&i| (pending[i] != 0, ranks[i] == 0, pending[i]))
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
    let mut boxes = pack(
        &cards.iter().map(Card::size).collect::<Vec<_>>(),
        wires,
        vertical,
    );
    for (card, rect) in cards.iter().zip(&mut boxes) {
        if let Some(point) = card.position {
            *rect = Rect::from_center_size(point, rect.size());
        }
    }
    boxes
}

pub(super) fn pack(sizes: &[Vec2], wires: &[Wire], vertical: bool) -> Vec<Rect> {
    let rows = rows(sizes.len(), wires);
    let mut boxes = vec![Rect::NOTHING; sizes.len()];
    let orient = |v: Vec2| if vertical { vec2(v.y, v.x) } else { v };
    let mut across = 0.;
    let gap = if wires.iter().any(|e| !e.label.is_empty()) && !vertical {
        142.
    } else {
        76.
    };
    for row in rows {
        let width = row.iter().map(|&i| orient(sizes[i]).x).fold(0., f32::max);
        let height = row
            .iter()
            .map(|&i| orient(sizes[i]).y + GUTTER)
            .sum::<f32>()
            - GUTTER;
        let mut y = -height * 0.5;
        for i in row {
            let size = sizes[i];
            let h = orient(size).y;
            let center = orient(vec2(across + width * 0.5, y + h * 0.5)).to_pos2();
            boxes[i] = Rect::from_center_size(center, size);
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

fn route(
    start: Pos2,
    end: Pos2,
    boxes: &[Rect],
    lane: f32,
    outer: &mut [f32; 2],
    gap: f32,
) -> Vec<Pos2> {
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
    outer[side] += if above { -gap } else { gap };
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

// Feedback wires can approach the same target from the same side. Keep
// their bends on separate tracks through the gutter, without moving any
// authored position or reducing clearance around an arrowhead.
fn separate(points: &mut [Pos2], boxes: &[Rect], channels: &mut Vec<Rect>) {
    for i in (1..points.len().saturating_sub(2)).step_by(2) {
        let (a, b) = (points[i], points[i + 1]);
        if (a.y - b.y).abs() < 1. {
            continue;
        }
        let initial = Rect::from_two_pos(a, b);
        let mut track = initial;
        for delta in [0., -10., 10., -20., 20., -30., 30.] {
            let (u, v) = (a + vec2(delta, 0.), b + vec2(delta, 0.));
            let bounds = Rect::from_two_pos(u, v);
            if channels.iter().any(|c| c.intersects(bounds)) {
                continue;
            }
            if i == 1 && u.x - points[0].x < 11.
                || i + 3 == points.len() && points[i + 2].x - v.x < 12.
            {
                continue;
            }
            if [points[i - 1], u, v, points[i + 2]]
                .windows(2)
                .all(|seg| clear_segment(seg[0], seg[1], boxes))
            {
                points[i] = u;
                points[i + 1] = v;
                track = bounds;
                break;
            }
        }
        channels.push(track.expand(7.));
    }
}

// Two fields can exchange places across a gutter. Diagonal middles keep
// their paths distinct, with a horizontal landing for each arrow and label.
fn field_path(
    a: Pos2,
    b: Pos2,
    other: Rect,
    caption: &str,
    boxes: &[Rect],
    channels: &mut Vec<Rect>,
) -> Option<Vec<Pos2>> {
    if b.x - a.x > 48. && clear_segment(a, b, boxes) {
        if (a.y - b.y).abs() < 0.1 {
            return Some(vec![a, b]);
        }
        let x = a.x + (b.x - a.x) * 0.65;
        let d = ((a.y - b.y).abs() * 0.5)
            .clamp(9., 21.)
            .min((b.x - a.x) * 0.2);
        return Some(vec![a, pos2(x - d, a.y), pos2(x + d, b.y), b]);
    }
    // A vertical stack still has side ports. Use the nearest unoccupied
    // track along the right edge, preserving the original row coordinates.
    if a.x < other.left() || a.x > other.right() + 6. || (a.y - b.y).abs() < 5. {
        return None;
    }
    let end = pos2(other.right(), b.y);
    let room = link_label(caption, &[a, b]).map_or(0., |r| r.width() * 0.5 + 5.);
    for step in 0..16 {
        let x = a.x.max(end.x) + room + 24. + step as f32 * 13.;
        let points = vec![a, pos2(x, a.y), pos2(x, b.y), end];
        let lane = Rect::from_two_pos(points[1], points[2]).expand2(vec2(room, 0.));
        if !channels.iter().any(|r| r.intersects(lane))
            && points
                .windows(2)
                .all(|pair| clear_segment(pair[0], pair[1], boxes))
        {
            channels.push(lane.expand(7.));
            return Some(points);
        }
    }
    None
}

pub(super) fn paths(
    cards: &[Card],
    boxes: &[Rect],
    wires: &[Wire],
    vertical: bool,
) -> Vec<Vec<Pos2>> {
    let vertical = vertical && !wires.iter().any(Wire::field_link);
    let orient = |v: Pos2| if vertical { pos2(v.y, v.x) } else { v };
    let oriented: Vec<_> = boxes
        .iter()
        .map(|r| Rect::from_two_pos(orient(r.min), orient(r.max)))
        .collect();
    let bounds = oriented.iter().copied().fold(Rect::NOTHING, Rect::union);
    let mut outer = [bounds.top(), bounds.bottom()];
    let mut channels = Vec::new();
    let starts = terminals(wires, &oriented, false);
    let ends = terminals(wires, &oriented, true);
    starts
        .into_iter()
        .zip(ends)
        .zip(wires)
        .map(|((a, b), wire)| {
            if wire.field_link()
                && let Some(path) = field_path(
                    a,
                    b,
                    oriented[wire.to.node],
                    &wire.label,
                    &oriented,
                    &mut channels,
                )
            {
                return path;
            }
            let lane = ((a.y - b.y) * 0.08).clamp(-12., 12.);
            let gap = if vertical && !wire.label.is_empty() {
                30. + wire.label.chars().take(17).count() as f32 * 7.
            } else {
                34.
            };
            let mut points = route(a, b, &oriented, lane, &mut outer, gap);
            separate(&mut points, &oriented, &mut channels);
            let inset = |port: Port, point: Pos2| {
                let r = oriented[port.node];
                let d = (2. * (r.center().y - point.y).abs() / r.height()).clamp(0., 1.);
                let inset = match cards[port.node].shape {
                    Shape::Diamond => d,
                    Shape::Ellipse | Shape::Start | Shape::End => 1. - (1. - d * d).sqrt(),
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

// Two horizontal landings separated by a short jog can share one label.
// Score the whole span as well as each leg. The caption covers the jog and
// leaves both tips visible. A return path must not borrow space off the line.
fn label_runs(path: &[Pos2], width: f32) -> impl Iterator<Item = [Pos2; 2]> {
    let bridge = match path {
        &[a, b, c, d]
            if (a.y - d.y).abs() < 10.
                && (a.x - d.x).abs() >= width + 20.
                && a.y == b.y
                && c.y == d.y
                && b.x == c.x
                && (a.x - b.x) * (b.x - d.x) >= 0. =>
        {
            Some([a, d])
        }
        _ => None,
    };
    bridge.into_iter().chain(path.array_windows().copied())
}

// A label is also the edge's click target. Place it once, on the worker,
// using the same geometry for painting and picking. Prefer clean, straight
// runs and leave room at both ends for the arrowheads.
pub(super) fn labels(wires: &[Wire], boxes: &[Rect], paths: &[Vec<Pos2>]) -> Vec<Option<Rect>> {
    let mut reserved: Vec<_> = boxes.iter().map(|b| b.expand(7.)).collect();
    let lines: Vec<_> = paths
        .iter()
        .enumerate()
        .flat_map(|(index, path)| {
            path.windows(2)
                .map(move |seg| (index, Rect::from_two_pos(seg[0], seg[1]).expand(2.)))
        })
        .collect();
    wires
        .iter()
        .zip(paths)
        .enumerate()
        .map(|(index, (wire, path))| {
            let default = link_label(&wire.label, path)?;
            let mut best = (i32::MAX, default);
            for pair in label_runs(path, default.width()) {
                let delta = pair[1] - pair[0];
                let run = delta.length();
                if run < 8. {
                    continue;
                }
                let extent = if delta.x.abs() > delta.y.abs() {
                    default.width()
                } else {
                    default.height()
                };
                for t in [0.5f32, 0.33, 0.67] {
                    let rect = Rect::from_center_size(pair[0].lerp(pair[1], t), default.size());
                    let free = run * t.min(1. - t) - extent * 0.5;
                    let mut score = (10. - free).max(0.) as i32 * 10 - run.min(240.) as i32 / 10;
                    if reserved.iter().any(|r| r.intersects(rect)) {
                        score += 5000;
                    }
                    if score >= best.0 {
                        continue;
                    }
                    if lines
                        .iter()
                        .any(|&(other, r)| other != index && r.intersects(rect))
                    {
                        score += 100;
                    }
                    if score < best.0 {
                        best = (score, rect)
                    }
                }
            }
            reserved.push(best.1.expand(4.));
            Some(best.1)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_small_jog_between_cards_leaves_both_ends_of_the_association_visible() {
        let wire = Wire::new(0, 1, "1 places 0..*");
        let mut path = vec![pos2(0., 0.), pos2(70., 0.), pos2(70., 8.), pos2(142., 8.)];
        for _ in 0..2 {
            let label = labels(
                std::slice::from_ref(&wire),
                &[],
                std::slice::from_ref(&path),
            )[0]
            .unwrap();
            assert_eq!(label.center(), pos2(71., 4.));
            assert!(label.left() > 10. && label.right() < 132.);
            path.reverse();
        }
        path[2].y = 60.;
        path[3].y = 60.;
        assert_eq!(label_runs(&path, 100.).count(), 3);
    }

    #[test]
    fn swapped_columns_cross_once_and_keep_their_row_anchors_in_every_direction() {
        let cards = vec![
            Card {
                rows: vec![("id".into(), "int".into()); 12],
                ..Card::new("Data")
            };
            2
        ];
        let wires: Vec<_> = [(10, 11, "Author"), (11, 10, "")]
            .into_iter()
            .map(|(from, to, label)| {
                let mut w = Wire::new(0, 1, label);
                w.from.row = Some(from);
                w.to.row = Some(to);
                w
            })
            .collect();
        for vertical in [false, true] {
            let mut board = Board::new(cards.clone(), wires.clone(), vertical);
            for _ in 0..2 {
                for (w, path) in wires.iter().zip(&board.paths) {
                    let row = |p: Port| {
                        board.boxes[p.node].top() + HEADER + (p.row.unwrap() as f32 + 0.5) * ROW
                    };
                    assert_eq!(path[0].y, row(w.from));
                    assert_eq!(path.last().unwrap().y, row(w.to));
                    assert!(path.windows(2).all(|pair| clear_segment(
                        pair[0],
                        pair[1],
                        &board.boxes
                    )));
                }
                let middle = |i: usize| &board.paths[i][1..3];
                if vertical {
                    let label = board.labels[0].unwrap();
                    assert!(!label.intersects(Rect::from_two_pos(middle(1)[0], middle(1)[1])));
                } else {
                    for i in 0..2 {
                        assert!((middle(i)[0].x - middle(i)[1].x).abs() > 10.);
                    }
                    assert!(!board.labels[0].unwrap().contains(middle(1)[0]));
                }
                board.mirror(vertical);
            }
        }
    }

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

    #[test]
    fn feedback_loops_keep_the_entry_path_and_separate_the_events() {
        let mut cards: Vec<_> = (0..5).map(|i| Card::new(&i.to_string())).collect();
        cards[0].shape = Shape::Start;
        cards[4].shape = Shape::End;
        let wires: Vec<_> = [
            (0, 1, ""),
            (1, 2, "Start"),
            (2, 3, "Pause"),
            (3, 2, "Resume"),
            (2, 1, "Save"),
            (1, 4, ""),
            (3, 1, "Cancel"),
        ]
        .into_iter()
        .map(|(i, j, s)| Wire::new(i, j, s))
        .collect();
        for vertical in [true, false] {
            let boxes = layout(&cards, &wires, vertical);
            let axis = |r: Rect| if vertical { r.center().y } else { r.center().x };
            assert!(
                axis(boxes[0]) < axis(boxes[1])
                    && axis(boxes[1]) < axis(boxes[2])
                    && axis(boxes[2]) < axis(boxes[3])
            );
            let paths = paths(&cards, &boxes, &wires, vertical);
            let feedback_lane =
                |path: &[Pos2]| Rect::from_two_pos(path[path.len() - 3], path[path.len() - 2]);
            assert!(
                !feedback_lane(&paths[4])
                    .expand(7.)
                    .intersects(feedback_lane(&paths[6])),
                "{vertical} {paths:?}"
            );
            let labels = labels(&wires, &boxes, &paths);
            for (i, label) in labels.iter().enumerate() {
                if let Some(rect) = label {
                    assert!(!boxes.iter().any(|r| r.intersects(*rect)));
                    assert!(
                        !labels[..i].iter().flatten().any(|r| r.intersects(*rect)),
                        "{labels:?}"
                    );
                }
            }
        }
    }
}
