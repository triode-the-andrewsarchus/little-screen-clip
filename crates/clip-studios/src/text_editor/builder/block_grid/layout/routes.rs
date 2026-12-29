//! Block grids have no single flow direction. Test horizontal and vertical
//! exits against the occupied cells and reserve channels for parallel links.
use super::*;

fn exits(r: Rect, other: Pos2) -> [Pos2; 2] {
    [
        if other.x >= r.center().x {
            r.right_center()
        } else {
            r.left_center()
        },
        if other.y >= r.center().y {
            r.center_bottom()
        } else {
            r.center_top()
        },
    ]
}

fn length(points: &[Pos2]) -> f32 {
    points.windows(2).map(|w| w[0].distance(w[1])).sum()
}

fn candidates(a: Rect, b: Rect, lane: f32) -> Vec<Vec<Pos2>> {
    let [x, y] = exits(a, b.center());
    let [u, v] = exits(b, a.center());
    let mut out = vec![];
    if a != b {
        if x.y == u.y {
            out.push(vec![x, u])
        }
        if y.x == v.x {
            out.push(vec![y, v])
        }
        out.push(vec![x, pos2(v.x, x.y), v]);
        out.push(vec![y, pos2(y.x, u.y), u]);
        let mid = a.center().lerp(b.center(), 0.5);
        out.push(vec![x, pos2(mid.x, x.y), pos2(mid.x, u.y), u]);
        out.push(vec![y, pos2(y.x, mid.y), pos2(v.x, mid.y), v]);
    } else {
        out.push(vec![
            x,
            x + vec2(lane, 0.),
            a.right_bottom() + Vec2::splat(lane),
            y + vec2(0., lane),
            y,
        ]);
    }
    for (p, q, offset) in [
        (a.center_top(), b.center_top(), vec2(0., -lane)),
        (a.center_bottom(), b.center_bottom(), vec2(0., lane)),
        (a.left_center(), b.left_center(), vec2(-lane, 0.)),
        (a.right_center(), b.right_center(), vec2(lane, 0.)),
    ] {
        let (r, t) = (p + offset, q + offset);
        if r.x == t.x || r.y == t.y {
            out.push(vec![p, r, t, q]);
        } else {
            out.push(vec![p, r, pos2(r.x, t.y), t, q]);
            out.push(vec![p, r, pos2(t.x, r.y), t, q]);
        }
    }
    out
}

fn score(points: &[Pos2], boxes: &[Rect], channels: &[Rect]) -> f32 {
    let mut cost = length(points) + points.len() as f32 * 12.;
    for w in points.windows(2) {
        if !canvas::clear_segment(w[0], w[1], boxes) {
            cost += 10000.
        }
        let seg = Rect::from_two_pos(w[0], w[1]);
        if channels
            .iter()
            .any(|r| r.intersect(seg).size().max_elem() > 8. && r.intersects(seg))
        {
            cost += 420.;
        }
    }
    cost
}

fn place_label(text: &str, path: &[Pos2], boxes: &[Rect]) -> Option<Rect> {
    let label = canvas::link_label(text, path)?;
    for step in [
        Vec2::ZERO,
        vec2(0., -22.),
        vec2(0., 22.),
        vec2(44., 0.),
        vec2(-44., 0.),
    ] {
        let r = label.translate(step);
        if !boxes.iter().any(|b| b.intersects(r)) {
            return Some(r);
        }
    }
    // Adjacent cells can have less space between them than the full text.
    // Fit the label in the gutter. Its field always keeps the entire value.
    Some(Rect::from_center_size(
        label.center(),
        vec2(GX - 10., label.height()),
    ))
}

pub(super) fn make(grid: &Grid, tiles: &[Tile], slots: &[Slot]) -> Vec<Route> {
    let mut boxes = vec![];
    for (item, tile) in grid.items.iter().zip(tiles).skip(1) {
        let r = tile.rect;
        if item.group() {
            let title = short(item.caption(), tile.caption_limit());
            boxes.push(Rect::from_min_size(
                r.min,
                vec2(title.chars().count() as f32 * 8. + 20., HEADER - 10.),
            ));
            boxes.push(Rect::from_min_size(
                r.right_top() - vec2(82., 0.),
                vec2(82., HEADER - 10.),
            ));
        } else if !item.gap() {
            boxes.push(r)
        }
    }
    boxes.extend(
        slots
            .iter()
            .filter(|s| matches!(s.place, edit::Place::Tail(..)))
            .map(|s| Rect::from_center_size(s.rect.center(), Vec2::splat(17.))),
    );
    let mut channels = vec![];
    // Reserve straight routes through explicit gaps first. A diagonal
    // connection can take a different elbow, while a straight wire has
    // only one route through a particular gap.
    let mut order: Vec<_> = grid.links.iter().enumerate().collect();
    order.sort_by_key(|(_, link)| {
        let [a, b] = link.ends.map(|j| tiles[j].rect.center());
        a.x != b.x && a.y != b.y
    });
    let mut routes: Vec<_> = order
        .into_iter()
        .map(|(i, link)| {
            let [a, b] = link.ends.map(|j| tiles[j].rect);
            let lane = 16. + (i % 3) as f32 * 6.;
            let points = candidates(a, b, lane)
                .into_iter()
                .filter(|p| p.windows(2).all(|w| w[0] != w[1]))
                .map(|p| (score(&p, &boxes, &channels), p))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map_or_else(|| vec![a.right_center(), b.left_center()], |(_, p)| p);
            channels.extend(
                points
                    .windows(2)
                    .map(|w| Rect::from_two_pos(w[0], w[1]).expand(2.)),
            );
            let label = place_label(&link.data.label, &points, &boxes);
            if let Some(rect) = label {
                boxes.push(rect)
            }
            (i, Route { points, label })
        })
        .collect();
    routes.sort_by_key(|(i, _)| *i);
    routes.into_iter().map(|(_, r)| r).collect()
}
