//! The same centered tiles drive similarity scoring, rendering and hit testing.
use super::index::{Glyph, similarity};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

pub const CENTER: usize = 0;
const RINGS: [(f32, usize); 6] = [
    (56., 1),
    (44., 4),
    (35., 8),
    (31., 11),
    (26., 14),
    (24., 19),
];
const COLUMNS: usize = 8;
const ROWS: usize = 23;
const EDGE: f32 = 22.;
pub const SIZE: Vec2 = vec2(512. + 2. * EDGE * COLUMNS as f32, 512.);
pub const CELLS: usize = {
    let mut count = 1 + 2 * COLUMNS * ROWS;
    let mut ring = 0;
    while ring < RINGS.len() {
        count += 4 * (1 + RINGS[ring].1);
        ring += 1;
    }
    count
};

// Each ring adds four square corners and evenly divided strips between them.
// Wide displays have extra room at the sides for the most distant matches.
pub static TILES: LazyLock<Vec<Rect>> = LazyLock::new(|| {
    let mut tiles = vec![Rect::from_center_size(Pos2::ZERO, Vec2::splat(80.))];
    let mut radius = 40.;
    for (thickness, count) in RINGS {
        let mid = radius + thickness / 2.;
        let step = 2. * radius / count as f32;
        for sign in [-1., 1.] {
            let edge = sign * mid;
            for x in [-mid, mid] {
                tiles.push(Rect::from_center_size(
                    pos2(x, edge),
                    Vec2::splat(thickness),
                ));
            }
            for n in 0..count {
                let along = (n as f32 + 0.5) * step - radius;
                tiles.push(Rect::from_center_size(
                    pos2(along, edge),
                    vec2(step, thickness),
                ));
                tiles.push(Rect::from_center_size(
                    pos2(edge, along),
                    vec2(thickness, step),
                ));
            }
        }
        radius += thickness;
    }
    let height = radius * 2. / ROWS as f32;
    for col in 0..COLUMNS {
        let x = radius + (col as f32 + 0.5) * EDGE;
        for row in 0..ROWS {
            let y = (row as f32 + 0.5) * height - radius;
            for side in [-x, x] {
                tiles.push(Rect::from_center_size(pos2(side, y), vec2(EDGE, height)));
            }
        }
    }
    tiles
});

// Tiles that share an edge carry twice the weight of corner contacts.
static NEIGHBORS: LazyLock<Vec<Vec<(usize, i32)>>> = LazyLock::new(|| {
    TILES
        .iter()
        .enumerate()
        .map(|(cell, rect)| {
            TILES
                .iter()
                .enumerate()
                .filter_map(|(other, tile)| {
                    if other == cell || !rect.expand(0.01).intersects(*tile) {
                        return None;
                    }
                    let overlap = rect.intersect(*tile).size().max_elem();
                    Some((other, if overlap > 1. { 2 } else { 1 }))
                })
                .collect()
        })
        .collect()
});

struct Layout {
    ranks: Vec<usize>,
    similarity: Vec<Vec<i32>>,
}

impl Layout {
    // Score the change in edges incident to this site. The edge joining the
    // swapped pair remains identical and must not be counted as a self-match.
    fn gain(&self, here: usize, there: usize) -> i32 {
        let old = self.ranks[here];
        let new = self.ranks[there];
        // Charge about 1% of a perfect Dice score per rank displaced.
        // A strong local cluster can offset this, but distant swaps cost more.
        let cost = |rank: usize| here.abs_diff(rank) as i32 * 650;
        let mut gain = cost(old) - cost(new);
        for &(neighbor, weight) in &NEIGHBORS[here] {
            if neighbor != there {
                let n = self.ranks[neighbor];
                gain += weight * (self.similarity[new][n] - self.similarity[old][n]);
            }
        }
        gain
    }

    fn improve(&mut self, cells: &[usize]) -> bool {
        let mut changed = false;
        for (i, &a) in cells.iter().enumerate() {
            let mut best = (0, a);
            // Restrict swaps to neighboring ranks to keep the rings ordered
            // and the cost of each refinement pass bounded.
            for &b in cells[i + 1..].iter().take(96) {
                let change = self.gain(a, b) + self.gain(b, a);
                if change > best.0 {
                    best = (change, b);
                }
            }
            if best.0 > 0 {
                self.ranks.swap(a, best.1);
                changed = true;
            }
        }
        changed
    }
}

/// Input is ranked by similarity to the query, with the anchor at rank zero.
pub fn arrange(glyphs: &[Glyph], ranked: &mut [usize], language: u8, cancel: &AtomicBool) {
    if ranked.len() != CELLS {
        return;
    }
    let order: Vec<_> = (0..CELLS).collect();
    let similarity = ranked
        .iter()
        .map(|&a| {
            ranked
                .iter()
                .map(|&b| similarity(&glyphs[a], &glyphs[b], language) as i32)
                .collect()
        })
        .collect();
    let mut layout = Layout {
        ranks: order.clone(),
        similarity,
    };
    for _ in 0..6 {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let inner = layout.improve(&order[1..9]);
        let outer = layout.improve(&order[9..]);
        if !inner && !outer {
            break;
        }
    }
    let original = ranked.to_vec();
    for (cell, rank) in ranked.iter_mut().zip(layout.ranks) {
        *cell = original[rank];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::index::{Query, START, load, search};

    fn axis_score(glyphs: &[Glyph], indices: &[usize], horizontal: bool) -> u32 {
        let mut sum = 0;
        for (i, neighbors) in NEIGHBORS.iter().enumerate() {
            for &(j, weight) in neighbors {
                let overlap = TILES[i].intersect(TILES[j]);
                if weight == 2 && (overlap.height() > overlap.width()) == horizontal {
                    sum += similarity(&glyphs[indices[i]], &glyphs[indices[j]], 0);
                }
            }
        }
        sum
    }

    #[test]
    fn rings_cover_the_map_once_and_shrink_toward_the_edges() {
        assert_eq!(TILES.len(), CELLS);
        assert_eq!(TILES[CENTER].center(), Pos2::ZERO);
        assert_eq!(NEIGHBORS[CENTER].len(), 8);
        let bounds = Rect::from_center_size(Pos2::ZERO, SIZE);
        let mut area = 0.;
        let mut previous = f32::MAX;
        for (i, tile) in TILES.iter().enumerate() {
            let side = tile.size().min_elem();
            assert!(side <= previous + 0.01 && side >= EDGE - 0.01);
            previous = side;
            assert!(bounds.expand(0.01).contains_rect(*tile));
            assert!(
                TILES[..i]
                    .iter()
                    .all(|other| !tile.shrink(0.01).intersects(*other))
            );
            area += tile.area();
        }
        assert!((area - bounds.area()).abs() < 5.);
    }

    #[test]
    fn map_preserves_center_and_neighbors_and_improves_both_axes() {
        let glyphs = load();
        for ch in [START, '⬅', '☆'] {
            let mut ranked = search(&glyphs, &Query::Similar(ch, 0), "All");
            ranked.insert(0, glyphs.binary_search_by_key(&ch, |g| g.ch).unwrap());
            let mut mapped = ranked.clone();
            arrange(&glyphs, &mut mapped, 0, &AtomicBool::new(false));
            assert_eq!(mapped[CENTER], ranked[0]);
            let mut inner = mapped[..9].to_vec();
            inner.sort_unstable();
            let mut expected = ranked[..9].to_vec();
            expected.sort_unstable();
            assert_eq!(inner, expected);
            for horizontal in [true, false] {
                let old = axis_score(&glyphs, &ranked, horizontal);
                let new = axis_score(&glyphs, &mapped, horizontal);
                assert!(new > old, "{ch} horizontal {horizontal}: {new} vs {old}");
            }
            mapped.sort_unstable();
            ranked.sort_unstable();
            assert_eq!(mapped, ranked);
        }
    }
}
